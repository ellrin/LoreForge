//! Minecraft-style ~200-piece modular grid world grammar (`DistrictBlueprint`)
//! and deterministic 4-gate spatial topology validator:
//!   Gate 1: Whitelist piece ID check (zero hallucinated props such as ramen shops)
//!   Gate 2: Zero voxel collision at identical `(x, y, z)`
//!   Gate 3: Open doorway faces a walkable road/plaza approach cell
//!   Gate 4: BFS 100% walkability from `spawn_cell` -> every open door -> every indoor fixture

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};

use crate::schema::{BuildingPowerState, BuildingPrefab, CompiledDistrict, DomainArchetype};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LayoutPreset {
    LinearAvenue,
    CentralPlaza,
    BranchingCampus,
}

impl LayoutPreset {
    pub fn parse_str(s: &str) -> Option<Self> {
        match s {
            "linear-avenue" | "linear" => Some(Self::LinearAvenue),
            "central-plaza" | "plaza" => Some(Self::CentralPlaza),
            "branching-campus" | "branching" => Some(Self::BranchingCampus),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PieceCategory {
    RoadTerrain,
    BuildingShell,
    IndoorFixture,
    AmbientProp,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModularPieceSpec {
    pub id: &'static str,
    pub category: PieceCategory,
    pub walkable: bool,
    pub blocks_movement: bool,
    pub texture_asset: &'static str,
    pub default_height: f32,
    pub label_zh: &'static str,
}

/// Canonical modular piece whitelist. Every `PlacedPiece.piece_id` in any blueprint
/// (whether compiled from a course pack or proposed by an LLM) must exist here.
pub fn piece_catalog() -> &'static [ModularPieceSpec] {
    &[
        // 1. Road & Terrain (y = 0)
        ModularPieceSpec {
            id: "road.asphalt-straight",
            category: PieceCategory::RoadTerrain,
            walkable: true,
            blocks_movement: false,
            texture_asset: "textures/tex-road-asphalt-wet.png",
            default_height: 0.12,
            label_zh: "雨夜直路",
        },
        ModularPieceSpec {
            id: "road.sidewalk-slate",
            category: PieceCategory::RoadTerrain,
            walkable: true,
            blocks_movement: false,
            texture_asset: "textures/tex-sidewalk-slate.png",
            default_height: 0.16,
            label_zh: "石板人行道",
        },
        ModularPieceSpec {
            id: "road.plaza-hex",
            category: PieceCategory::RoadTerrain,
            walkable: true,
            blocks_movement: false,
            texture_asset: "textures/tex-plaza-hex.png",
            default_height: 0.14,
            label_zh: "廣場幾何磚",
        },
        ModularPieceSpec {
            id: "floor.interior-tech",
            category: PieceCategory::RoadTerrain,
            walkable: true,
            blocks_movement: false,
            texture_asset: "textures/tex-interior-floor-tech.png",
            default_height: 0.14,
            label_zh: "機房防靜電地板",
        },
        ModularPieceSpec {
            id: "floor.interior-warm",
            category: PieceCategory::RoadTerrain,
            walkable: true,
            blocks_movement: false,
            texture_asset: "textures/tex-interior-floor-warm.png",
            default_height: 0.14,
            label_zh: "講堂複合木地板",
        },
        // 2. Building Shell (y = 1 walls/portals, y = 2 roofs/signs)
        ModularPieceSpec {
            id: "wall.concrete-cyber",
            category: PieceCategory::BuildingShell,
            walkable: false,
            blocks_movement: true,
            texture_asset: "textures/tex-wall-concrete-cyber.png",
            default_height: 2.2,
            label_zh: "清水模建築牆",
        },
        ModularPieceSpec {
            id: "wall.titanium-panel",
            category: PieceCategory::BuildingShell,
            walkable: false,
            blocks_movement: true,
            texture_asset: "textures/tex-wall-titanium-panel.png",
            default_height: 2.2,
            label_zh: "深鈦模組外牆",
        },
        ModularPieceSpec {
            id: "wall.glass-facade",
            category: PieceCategory::BuildingShell,
            walkable: false,
            blocks_movement: true,
            texture_asset: "textures/tex-wall-glass-facade.png",
            default_height: 2.2,
            label_zh: "玻璃幕牆",
        },
        ModularPieceSpec {
            id: "wall.warm-stone",
            category: PieceCategory::BuildingShell,
            walkable: false,
            blocks_movement: true,
            texture_asset: "textures/tex-wall-warm-architectural.png",
            default_height: 2.2,
            label_zh: "現代暖灰石牆",
        },
        ModularPieceSpec {
            id: "shell.open-portal",
            category: PieceCategory::BuildingShell,
            walkable: true,
            blocks_movement: false,
            texture_asset: "textures/tex-trim-lightstrip.png",
            default_height: 2.2,
            label_zh: "敞開門廊",
        },
        ModularPieceSpec {
            id: "shell.roof-slab",
            category: PieceCategory::BuildingShell,
            walkable: false,
            blocks_movement: false,
            texture_asset: "textures/tex-roof-industrial.png",
            default_height: 0.25,
            label_zh: "建築平屋頂",
        },
        ModularPieceSpec {
            id: "shell.signboard",
            category: PieceCategory::BuildingShell,
            walkable: false,
            blocks_movement: false,
            texture_asset: "textures/tex-trim-lightstrip.png",
            default_height: 0.55,
            label_zh: "動態招牌座",
        },
        ModularPieceSpec {
            id: "shell.power-strip",
            category: PieceCategory::BuildingShell,
            walkable: false,
            blocks_movement: false,
            texture_asset: "textures/tex-trim-lightstrip.png",
            default_height: 1.8,
            label_zh: "供電狀態直燈",
        },
        // 3. Indoor Teaching Fixtures (y = 1)
        ModularPieceSpec {
            id: "equip.control-hub",
            category: PieceCategory::IndoorFixture,
            walkable: false,
            blocks_movement: true,
            texture_asset: "textures/tex-equip-console-panel.png",
            default_height: 1.9,
            label_zh: "控制平面中樞",
        },
        ModularPieceSpec {
            id: "equip.server-rack",
            category: PieceCategory::IndoorFixture,
            walkable: false,
            blocks_movement: true,
            texture_asset: "textures/tex-equip-server-rack.png",
            default_height: 1.55,
            label_zh: "工作節點機櫃",
        },
        ModularPieceSpec {
            id: "equip.holo-console",
            category: PieceCategory::IndoorFixture,
            walkable: false,
            blocks_movement: true,
            texture_asset: "textures/tex-equip-holo-grid.png",
            default_height: 1.05,
            label_zh: "全息操作台",
        },
        ModularPieceSpec {
            id: "equip.lab-bench",
            category: PieceCategory::IndoorFixture,
            walkable: false,
            blocks_movement: true,
            texture_asset: "textures/tex-equip-lab-bench.png",
            default_height: 0.95,
            label_zh: "實驗工作台",
        },
        ModularPieceSpec {
            id: "equip.medical-scanner",
            category: PieceCategory::IndoorFixture,
            walkable: false,
            blocks_movement: true,
            texture_asset: "textures/tex-equip-medical-panel.png",
            default_height: 1.4,
            label_zh: "醫學影像閱片台",
        },
        ModularPieceSpec {
            id: "equip.bookshelf",
            category: PieceCategory::IndoorFixture,
            walkable: false,
            blocks_movement: true,
            texture_asset: "textures/tex-equip-bookshelf.png",
            default_height: 1.8,
            label_zh: "數位檔案書架",
        },
        // 4. Ambient Props (y = 1 or y = 2, non-intrusive)
        ModularPieceSpec {
            id: "prop.street-lamp",
            category: PieceCategory::AmbientProp,
            walkable: false,
            blocks_movement: true,
            texture_asset: "textures/tex-wall-titanium-panel.png",
            default_height: 2.6,
            label_zh: "學院路燈",
        },
        ModularPieceSpec {
            id: "prop.guide-strip",
            category: PieceCategory::AmbientProp,
            walkable: true,
            blocks_movement: false,
            texture_asset: "textures/tex-trim-lightstrip.png",
            default_height: 0.04,
            label_zh: "地面導引光線",
        },
        ModularPieceSpec {
            id: "prop.plaza-pillar",
            category: PieceCategory::AmbientProp,
            walkable: false,
            blocks_movement: true,
            texture_asset: "textures/tex-wall-concrete-cyber.png",
            default_height: 2.8,
            label_zh: "廣場地標柱",
        },
    ]
}

pub fn lookup_piece(id: &str) -> Option<&'static ModularPieceSpec> {
    piece_catalog().iter().find(|p| p.id == id)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlacedPiece {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub rot: u16,
    pub piece_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub building_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub term_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FixtureAnchor {
    pub id: String,
    pub piece_id: String,
    pub role: String,
    pub title: String,
    pub summary_zh: String,
    pub cell: (i32, i32),
    pub stand_cell: (i32, i32),
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub term_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildingInteriorAnchor {
    pub building_id: String,
    pub stage_id: String,
    pub title: String,
    pub prefab: BuildingPrefab,
    pub power_state: BuildingPowerState,
    pub door_cell: (i32, i32),
    pub approach_cell: (i32, i32),
    pub interior_center: (i32, i32),
    pub bounds_min: (i32, i32),
    pub bounds_max: (i32, i32),
    pub fixtures: Vec<FixtureAnchor>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlueprintValidationReport {
    pub passed: bool,
    pub total_pieces: usize,
    pub reachable_buildings: usize,
    pub total_buildings: usize,
    pub reachable_fixtures: usize,
    pub total_fixtures: usize,
    pub unknown_pieces: Vec<String>,
    pub overlap_cells: Vec<(i32, i32, i32)>,
    pub invalid_rotations: usize,
    pub out_of_bounds_pieces: usize,
    pub blocked_doors: Vec<String>,
    pub unreachable_targets: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DistrictBlueprint {
    pub schema: String,
    pub district_id: String,
    pub title: String,
    pub layout_preset: LayoutPreset,
    pub grid_width: i32,
    pub grid_depth: i32,
    pub cell_size_m: f32,
    pub spawn_cell: (i32, i32),
    pub spawn_yaw_deg: f32,
    pub sky_asset: String,
    pub accent_color: String,
    pub pieces: Vec<PlacedPiece>,
    pub buildings: Vec<BuildingInteriorAnchor>,
    pub validation: BlueprintValidationReport,
}

/// Deterministic 4-gate spatial topology validator.
pub fn validate_blueprint(bp: &DistrictBlueprint) -> BlueprintValidationReport {
    let mut unknown_pieces = Vec::new();
    let mut overlap_cells = Vec::new();
    let mut invalid_rotations = 0usize;
    let mut out_of_bounds_pieces = 0usize;
    let mut blocked_doors = Vec::new();
    let mut unreachable_targets = Vec::new();

    let mut occupied: BTreeSet<(i32, i32, i32)> = BTreeSet::new();
    let mut ground_walkable: BTreeSet<(i32, i32)> = BTreeSet::new();
    let mut ground_blocked: BTreeSet<(i32, i32)> = BTreeSet::new();
    let mut exterior_road_cells: BTreeSet<(i32, i32)> = BTreeSet::new();

    for p in &bp.pieces {
        if p.x < 0 || p.x >= bp.grid_width || p.z < 0 || p.z >= bp.grid_depth || p.y < 0 {
            out_of_bounds_pieces += 1;
        }
        if !matches!(p.rot, 0 | 90 | 180 | 270) {
            invalid_rotations += 1;
        }
        let Some(spec) = lookup_piece(&p.piece_id) else {
            unknown_pieces.push(p.piece_id.clone());
            continue;
        };
        if !occupied.insert((p.x, p.y, p.z)) {
            overlap_cells.push((p.x, p.y, p.z));
        }
        if p.y == 0 && spec.walkable {
            ground_walkable.insert((p.x, p.z));
            if matches!(p.piece_id.as_str(), "road.asphalt-straight" | "road.sidewalk-slate" | "road.plaza-hex") {
                exterior_road_cells.insert((p.x, p.z));
            }
        }
        if p.y == 1 && spec.blocks_movement {
            ground_blocked.insert((p.x, p.z));
        }
    }

    let is_passable = |c: (i32, i32)| ground_walkable.contains(&c) && !ground_blocked.contains(&c);

    // Gate 3: every building's open door must be passable and face a passable road/plaza cell
    for b in &bp.buildings {
        if !is_passable(b.door_cell) || !is_passable(b.approach_cell) || !exterior_road_cells.contains(&b.approach_cell) {
            blocked_doors.push(b.building_id.clone());
        }
    }

    // Gate 4: BFS reachability from spawn_cell
    let mut visited: BTreeSet<(i32, i32)> = BTreeSet::new();
    let mut queue = VecDeque::new();
    if is_passable(bp.spawn_cell) {
        visited.insert(bp.spawn_cell);
        queue.push_back(bp.spawn_cell);
    }
    while let Some((cx, cz)) = queue.pop_front() {
        for (nx, nz) in [(cx + 1, cz), (cx - 1, cz), (cx, cz + 1), (cx, cz - 1)] {
            let next = (nx, nz);
            if is_passable(next) && visited.insert(next) {
                queue.push_back(next);
            }
        }
    }

    let mut reachable_buildings = 0usize;
    let mut reachable_fixtures = 0usize;
    let mut total_fixtures = 0usize;

    for b in &bp.buildings {
        let door_ok = visited.contains(&b.door_cell);
        let center_ok = visited.contains(&b.interior_center);
        if door_ok && center_ok {
            reachable_buildings += 1;
        } else {
            unreachable_targets.push(format!("building:{}", b.building_id));
        }
        for f in &b.fixtures {
            total_fixtures += 1;
            if visited.contains(&f.stand_cell) {
                reachable_fixtures += 1;
            } else {
                unreachable_targets.push(format!("fixture:{}:{}", b.building_id, f.id));
            }
        }
    }

    let passed = unknown_pieces.is_empty()
        && overlap_cells.is_empty()
        && invalid_rotations == 0
        && out_of_bounds_pieces == 0
        && blocked_doors.is_empty()
        && unreachable_targets.is_empty()
        && !bp.buildings.is_empty();

    BlueprintValidationReport {
        passed,
        total_pieces: bp.pieces.len(),
        reachable_buildings,
        total_buildings: bp.buildings.len(),
        reachable_fixtures,
        total_fixtures,
        unknown_pieces,
        overlap_cells,
        invalid_rotations,
        out_of_bounds_pieces,
        blocked_doors,
        unreachable_targets,
    }
}

struct BuildingSlot {
    origin_x: i32,
    origin_z: i32,
    /// Direction the open portal faces: 0 = South (+z), 180 = North (-z), 90 = East (+x), 270 = West (-x)
    door_facing: u16,
}

fn domain_materials(archetypes: &[DomainArchetype]) -> (&'static str, &'static str, &'static str) {
    if archetypes.contains(&DomainArchetype::MedicalImaging) {
        ("floor.interior-tech", "wall.warm-stone", "#38BDF8")
    } else if archetypes.contains(&DomainArchetype::DesignCraft)
        || archetypes.contains(&DomainArchetype::LanguageAcquisition)
    {
        ("floor.interior-warm", "wall.warm-stone", "#F59E0B")
    } else {
        ("floor.interior-tech", "wall.titanium-panel", "#A3FF12")
    }
}

/// Place a 5x5 open-portal modular building footprint at `(ox, oz)` with interior fixtures.
#[allow(clippy::too_many_arguments)]
fn stamp_modular_building(
    grid_map: &mut BTreeMap<(i32, i32, i32), PlacedPiece>,
    slot: &BuildingSlot,
    bldg: &crate::schema::CompiledBuilding,
    archetypes: &[DomainArchetype],
    floor_piece: &str,
    wall_piece: &str,
    accent: &str,
) -> BuildingInteriorAnchor {
    let w = 5;
    let d = 5;
    let ox = slot.origin_x;
    let oz = slot.origin_z;

    let (door_x, door_z, approach_x, approach_z) = match slot.door_facing {
        0 => (ox + 2, oz + d - 1, ox + 2, oz + d),
        180 => (ox + 2, oz, ox + 2, oz - 1),
        90 => (ox + w - 1, oz + 2, ox + w, oz + 2),
        _ => (ox, oz + 2, ox - 1, oz + 2),
    };

    let b_tint = match bldg.power_state {
        BuildingPowerState::Lit => accent,
        BuildingPowerState::Alert => "#FB7185",
        BuildingPowerState::Dim => "#64748B",
    };

    // Interior floor (y=0) + perimeter walls with open 1-cell portal (y=1) + roof corners/signboard (y=2)
    for dx in 0..w {
        for dz in 0..d {
            let x = ox + dx;
            let z = oz + dz;
            grid_map.insert(
                (x, 0, z),
                PlacedPiece {
                    x,
                    y: 0,
                    z,
                    rot: 0,
                    piece_id: floor_piece.into(),
                    tint: None,
                    label: None,
                    building_id: Some(bldg.id.clone()),
                    term_id: None,
                    role: None,
                },
            );

            let is_edge = dx == 0 || dx == w - 1 || dz == 0 || dz == d - 1;
            if is_edge {
                if x == door_x && z == door_z {
                    grid_map.insert(
                        (x, 1, z),
                        PlacedPiece {
                            x,
                            y: 1,
                            z,
                            rot: slot.door_facing,
                            piece_id: "shell.open-portal".into(),
                            tint: Some(b_tint.into()),
                            label: Some(bldg.title.clone()),
                            building_id: Some(bldg.id.clone()),
                            term_id: None,
                            role: Some("entrance".into()),
                        },
                    );
                    grid_map.insert(
                        (x, 2, z),
                        PlacedPiece {
                            x,
                            y: 2,
                            z,
                            rot: slot.door_facing,
                            piece_id: "shell.signboard".into(),
                            tint: Some(b_tint.into()),
                            label: Some(bldg.title.clone()),
                            building_id: Some(bldg.id.clone()),
                            term_id: None,
                            role: Some("signboard".into()),
                        },
                    );
                } else {
                    let is_ew_side = dx == 0 || dx == w - 1;
                    let is_window = (dx == 2 && (dz == 0 || dz == d - 1)) || (dz == 2 && is_ew_side);
                    let pid = if is_window { "wall.glass-facade" } else { wall_piece };
                    let wall_rot = if is_window && is_ew_side { 90 } else { 0 };
                    grid_map.insert(
                        (x, 1, z),
                        PlacedPiece {
                            x,
                            y: 1,
                            z,
                            rot: wall_rot,
                            piece_id: pid.into(),
                            tint: Some(b_tint.into()),
                            label: None,
                            building_id: Some(bldg.id.clone()),
                            term_id: None,
                            role: None,
                        },
                    );
                }
            }
            // Roof slab at y=2 on all building cells except the signboard cell
            if !(x == door_x && z == door_z) {
                grid_map.insert(
                    (x, 2, z),
                    PlacedPiece {
                        x,
                        y: 2,
                        z,
                        rot: 0,
                        piece_id: "shell.roof-slab".into(),
                        tint: Some(b_tint.into()),
                        label: None,
                        building_id: Some(bldg.id.clone()),
                        term_id: None,
                        role: Some("roof".into()),
                    },
                );
            }
        }
    }

    // Place signature interior fixtures that express spatial contrast:
    // Left side: 1 single hub (Control Plane / Primary Instrument)
    // Right side: 2 clustered racks (Worker Nodes / Execution Units)
    // Center rear: 1 Holo Console
    let (hub_piece, hub_title, hub_summary, cluster_piece, cluster_title, cluster_summary) =
        if archetypes.contains(&DomainArchetype::MedicalImaging) {
            (
                "equip.medical-scanner",
                "影像判讀主台",
                "負責檢視多平面切片與定位關鍵病灶區域。",
                "equip.lab-bench",
                "對照組樣本台",
                "並排比對正常與異常影像的灰階特徵。",
            )
        } else if archetypes.contains(&DomainArchetype::LanguageAcquisition)
            || archetypes.contains(&DomainArchetype::DesignCraft)
        {
            (
                "equip.bookshelf",
                "核心典籍與語料架",
                "彙整本單元的基礎結構與經典範式。",
                "equip.lab-bench",
                "實作練習工作台",
                "將核心原則直接轉化為可驗證作品。",
            )
        } else {
            (
                "equip.control-hub",
                "控制平面",
                "負責接收指令、排程決策與維護叢集期望狀態。",
                "equip.server-rack",
                "工作節點",
                "負責實際執行容器與承載應用程式負載。",
            )
        };

    // Place fixtures relative to the 5x5 interior (1..=3, 1..=3), leaving (2,2) and door entry clear.
    let (hub_cell, hub_stand, rack_cells, rack_stand, console_cell, console_stand) = match slot.door_facing {
        0 => (
            (ox + 1, oz + 2),
            (ox + 2, oz + 2),
            vec![(ox + 3, oz + 1), (ox + 3, oz + 2)],
            (ox + 2, oz + 2),
            (ox + 2, oz + 1),
            (ox + 2, oz + 2),
        ),
        180 => (
            (ox + 3, oz + 2),
            (ox + 2, oz + 2),
            vec![(ox + 1, oz + 2), (ox + 1, oz + 3)],
            (ox + 2, oz + 2),
            (ox + 2, oz + 3),
            (ox + 2, oz + 2),
        ),
        90 => (
            // Door faces East (+X); player walks West (-X): player's LEFT is +Z (oz+3), RIGHT is -Z (oz+1)
            (ox + 2, oz + 3),
            (ox + 2, oz + 2),
            vec![(ox + 1, oz + 1), (ox + 2, oz + 1)],
            (ox + 2, oz + 2),
            (ox + 1, oz + 2),
            (ox + 2, oz + 2),
        ),
        _ => (
            // Door faces West (-X); player walks East (+X): player's LEFT is -Z (oz+1), RIGHT is +Z (oz+3)
            (ox + 2, oz + 1),
            (ox + 2, oz + 2),
            vec![(ox + 2, oz + 3), (ox + 3, oz + 3)],
            (ox + 2, oz + 2),
            (ox + 3, oz + 2),
            (ox + 2, oz + 2),
        ),
    };

    let mut fixtures = Vec::new();

    grid_map.insert(
        (hub_cell.0, 1, hub_cell.1),
        PlacedPiece {
            x: hub_cell.0,
            y: 1,
            z: hub_cell.1,
            rot: slot.door_facing,
            piece_id: hub_piece.into(),
            tint: Some("#38BDF8".into()),
            label: Some(hub_title.into()),
            building_id: Some(bldg.id.clone()),
            term_id: Some("control-plane".into()),
            role: Some("primary-hub".into()),
        },
    );
    fixtures.push(FixtureAnchor {
        id: format!("{}-hub", bldg.id),
        piece_id: hub_piece.into(),
        role: "primary-hub".into(),
        title: hub_title.into(),
        summary_zh: hub_summary.into(),
        cell: hub_cell,
        stand_cell: hub_stand,
        term_id: Some("control-plane".into()),
    });

    for (idx, rc) in rack_cells.iter().enumerate() {
        grid_map.insert(
            (rc.0, 1, rc.1),
            PlacedPiece {
                x: rc.0,
                y: 1,
                z: rc.1,
                rot: slot.door_facing,
                piece_id: cluster_piece.into(),
                tint: Some("#F59E0B".into()),
                label: Some(format!("{} #{}", cluster_title, idx + 1)),
                building_id: Some(bldg.id.clone()),
                term_id: Some("worker-node".into()),
                role: Some("worker-cluster".into()),
            },
        );
    }
    fixtures.push(FixtureAnchor {
        id: format!("{}-workers", bldg.id),
        piece_id: cluster_piece.into(),
        role: "worker-cluster".into(),
        title: cluster_title.into(),
        summary_zh: cluster_summary.into(),
        cell: rack_cells[0],
        stand_cell: rack_stand,
        term_id: Some("worker-node".into()),
    });

    grid_map.insert(
        (console_cell.0, 1, console_cell.1),
        PlacedPiece {
            x: console_cell.0,
            y: 1,
            z: console_cell.1,
            rot: slot.door_facing,
            piece_id: "equip.holo-console".into(),
            tint: Some(accent.into()),
            label: Some("全息操作台".into()),
            building_id: Some(bldg.id.clone()),
            term_id: None,
            role: Some("holo-console".into()),
        },
    );
    fixtures.push(FixtureAnchor {
        id: format!("{}-console", bldg.id),
        piece_id: "equip.holo-console".into(),
        role: "holo-console".into(),
        title: "全息操作台".into(),
        summary_zh: "在此比對架構流向並執行實作指令。".into(),
        cell: console_cell,
        stand_cell: console_stand,
        term_id: None,
    });

    BuildingInteriorAnchor {
        building_id: bldg.id.clone(),
        stage_id: bldg.stage_id.clone(),
        title: bldg.title.clone(),
        prefab: bldg.prefab,
        power_state: bldg.power_state,
        door_cell: (door_x, door_z),
        approach_cell: (approach_x, approach_z),
        interior_center: (ox + 2, oz + 2),
        bounds_min: (ox, oz),
        bounds_max: (ox + w - 1, oz + d - 1),
        fixtures,
    }
}

/// Compile any `CompiledDistrict` into a 100% walkable, zero-overlap modular grid blueprint
/// in any of the 3 layout presets (`linear-avenue`, `central-plaza`, `branching-campus`).
pub fn compile_district_blueprint(district: &CompiledDistrict, preset: LayoutPreset) -> DistrictBlueprint {
    let (floor_piece, wall_piece, accent) = domain_materials(&district.archetypes);
    let mut grid_map: BTreeMap<(i32, i32, i32), PlacedPiece> = BTreeMap::new();
    let mut buildings = Vec::new();

    // Limit visible district cluster to first 6 key buildings for compact, responsive walkable grid
    let selected: Vec<_> = district.buildings.iter().take(6).collect();
    let count = selected.len();

    let (grid_width, grid_depth, spawn_cell, spawn_yaw_deg, slots) = match preset {
        LayoutPreset::LinearAvenue => {
            // Central vertical avenue at x = 7..=9; buildings lined on left (x=1..5, facing East)
            // and right (x=11..15, facing West), plus focal head tower at top center (x=6..10, z=1..5, facing South)!
            let rows = ((count.saturating_sub(1)) + 1) / 2;
            let depth = (12 + rows as i32 * 6).max(20);
            let width = 17;

            // Paint continuous central avenue from bottom spawn straight into the focal head tower
            for z in 6..depth - 1 {
                for x in 7..=9 {
                    let pid = if x == 8 { "road.asphalt-straight" } else { "road.sidewalk-slate" };
                    grid_map.insert(
                        (x, 0, z),
                        PlacedPiece {
                            x,
                            y: 0,
                            z,
                            rot: 0,
                            piece_id: pid.into(),
                            tint: None,
                            label: None,
                            building_id: None,
                            term_id: None,
                            role: None,
                        },
                    );
                }
            }
            // Sidewalk approach pads at x=6 and x=10 for side doors
            for r in 0..rows as i32 {
                let door_z = 9 + r * 6;
                for x in [6, 10] {
                    grid_map.insert(
                        (x, 0, door_z),
                        PlacedPiece {
                            x,
                            y: 0,
                            z: door_z,
                            rot: 0,
                            piece_id: "road.sidewalk-slate".into(),
                            tint: None,
                            label: None,
                            building_id: None,
                            term_id: None,
                            role: None,
                        },
                    );
                }
            }

            let mut s = Vec::new();
            // Slot 0: Head focal building directly straight ahead of spawn!
            s.push(BuildingSlot { origin_x: 6, origin_z: 1, door_facing: 0 });
            for i in 1..count {
                let r = ((i - 1) / 2) as i32;
                let oz = 7 + r * 6;
                if (i - 1) % 2 == 0 {
                    s.push(BuildingSlot { origin_x: 1, origin_z: oz, door_facing: 90 });
                } else {
                    s.push(BuildingSlot { origin_x: 11, origin_z: oz, door_facing: 270 });
                }
            }

            (width, depth, (8, 8), 0.0, s)
        }
        LayoutPreset::CentralPlaza => {
            // Wide central hexagonal plaza at x=7..=15, z=7..=15; up to 6 buildings arranged
            // symmetrically around the plaza perimeter with every open doorway facing inward!
            let width = 23;
            let depth = 23;
            for x in 6..=16 {
                for z in 6..=16 {
                    let is_center = (8..=14).contains(&x) && (8..=14).contains(&z);
                    let pid = if is_center { "road.plaza-hex" } else { "road.sidewalk-slate" };
                    grid_map.insert(
                        (x, 0, z),
                        PlacedPiece {
                            x,
                            y: 0,
                            z,
                            rot: 0,
                            piece_id: pid.into(),
                            tint: None,
                            label: None,
                            building_id: None,
                            term_id: None,
                            role: None,
                        },
                    );
                }
            }

            let candidate_slots = [
                BuildingSlot { origin_x: 9, origin_z: 1, door_facing: 0 },   // North focal
                BuildingSlot { origin_x: 1, origin_z: 6, door_facing: 90 },  // West-North
                BuildingSlot { origin_x: 17, origin_z: 6, door_facing: 270 }, // East-North
                BuildingSlot { origin_x: 1, origin_z: 12, door_facing: 90 }, // West-South
                BuildingSlot { origin_x: 17, origin_z: 12, door_facing: 270 }, // East-South
                BuildingSlot { origin_x: 9, origin_z: 17, door_facing: 180 }, // South
            ];
            let s = candidate_slots.into_iter().take(count).collect();
            (width, depth, (11, 11), 0.0, s)
        }
        LayoutPreset::BranchingCampus => {
            // T-junction campus: south stem road (x=11..=13, z=6..=21) branching left & right
            // along cross boulevard (x=2..=22, z=7..=9)
            let width = 25;
            let depth = 23;
            for z in 6..=21 {
                for x in 11..=13 {
                    let pid = if x == 12 { "road.asphalt-straight" } else { "road.sidewalk-slate" };
                    grid_map.insert(
                        (x, 0, z),
                        PlacedPiece {
                            x,
                            y: 0,
                            z,
                            rot: 0,
                            piece_id: pid.into(),
                            tint: None,
                            label: None,
                            building_id: None,
                            term_id: None,
                            role: None,
                        },
                    );
                }
            }
            for x in 2..=22 {
                for z in 7..=9 {
                    let pid = if z == 8 { "road.asphalt-straight" } else { "road.sidewalk-slate" };
                    grid_map.insert(
                        (x, 0, z),
                        PlacedPiece {
                            x,
                            y: 0,
                            z,
                            rot: 90,
                            piece_id: pid.into(),
                            tint: None,
                            label: None,
                            building_id: None,
                            term_id: None,
                            role: None,
                        },
                    );
                }
            }
            // Sidewalk approach pads to NW/NE/SW/SE wings and 6th SE-stem building
            for (ax, az) in [(4, 6), (20, 6), (4, 10), (20, 10), (14, 19)] {
                grid_map.insert(
                    (ax, 0, az),
                    PlacedPiece {
                        x: ax,
                        y: 0,
                        z: az,
                        rot: 0,
                        piece_id: "road.sidewalk-slate".into(),
                        tint: None,
                        label: None,
                        building_id: None,
                        term_id: None,
                        role: None,
                    },
                );
            }

            let candidate_slots = [
                BuildingSlot { origin_x: 10, origin_z: 1, door_facing: 0 },    // North head tower
                BuildingSlot { origin_x: 2, origin_z: 1, door_facing: 0 },     // NW wing
                BuildingSlot { origin_x: 18, origin_z: 1, door_facing: 0 },    // NE wing
                BuildingSlot { origin_x: 2, origin_z: 11, door_facing: 180 },  // SW wing
                BuildingSlot { origin_x: 18, origin_z: 11, door_facing: 180 }, // SE wing
                BuildingSlot { origin_x: 15, origin_z: 17, door_facing: 270 }, // SE stem
            ];
            let s = candidate_slots.into_iter().take(count).collect();
            (width, depth, (12, 10), 0.0, s)
        }
    };

    for (bldg, slot) in selected.into_iter().zip(slots.iter()) {
        let anchor = stamp_modular_building(
            &mut grid_map,
            slot,
            bldg,
            &district.archetypes,
            floor_piece,
            wall_piece,
            accent,
        );
        buildings.push(anchor);
    }

    let pieces: Vec<PlacedPiece> = grid_map.into_values().collect();

    let mut bp = DistrictBlueprint {
        schema: "lore.course.blueprint/1".into(),
        district_id: district.district_id.clone(),
        title: district.title.clone(),
        layout_preset: preset,
        grid_width,
        grid_depth,
        cell_size_m: 2.0,
        spawn_cell,
        spawn_yaw_deg,
        sky_asset: "skies/sky-night.png".into(),
        accent_color: accent.into(),
        pieces,
        buildings,
        validation: BlueprintValidationReport {
            passed: false,
            total_pieces: 0,
            reachable_buildings: 0,
            total_buildings: 0,
            reachable_fixtures: 0,
            total_fixtures: 0,
            unknown_pieces: vec![],
            overlap_cells: vec![],
            invalid_rotations: 0,
            out_of_bounds_pieces: 0,
            blocked_doors: vec![],
            unreachable_targets: vec![],
        },
    };
    bp.validation = validate_blueprint(&bp);
    bp
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{BuildingPowerState, BuildingPrefab, CompiledBuilding, CompiledDistrict, DomainArchetype};

    fn sample_district() -> CompiledDistrict {
        CompiledDistrict {
            district_id: "k8s-campaign".into(),
            title: "容器調度特區".into(),
            subtitle: "Kubernetes 核心機制".into(),
            archetypes: vec![DomainArchetype::SystemsEngineering],
            buildings: vec![
                CompiledBuilding {
                    id: "d01".into(),
                    stage_id: "01-control-plane".into(),
                    title: "調度塔".into(),
                    prefab: BuildingPrefab::ControlTower,
                    x: 0.0,
                    z: 0.0,
                    is_side: false,
                    power_state: BuildingPowerState::Lit,
                    prerequisites: vec![],
                    alert_terms: vec![],
                },
                CompiledBuilding {
                    id: "d02".into(),
                    stage_id: "02-pods".into(),
                    title: "容器機房".into(),
                    prefab: BuildingPrefab::ComputeRack,
                    x: 10.0,
                    z: 0.0,
                    is_side: false,
                    power_state: BuildingPowerState::Lit,
                    prerequisites: vec!["d01".into()],
                    alert_terms: vec![],
                },
                CompiledBuilding {
                    id: "d03".into(),
                    stage_id: "03-services".into(),
                    title: "閘道橋".into(),
                    prefab: BuildingPrefab::GatewayBridge,
                    x: 20.0,
                    z: 0.0,
                    is_side: false,
                    power_state: BuildingPowerState::Dim,
                    prerequisites: vec!["d02".into()],
                    alert_terms: vec![],
                },
                CompiledBuilding {
                    id: "d04".into(),
                    stage_id: "04-sched".into(),
                    title: "演算法實驗室".into(),
                    prefab: BuildingPrefab::ResearchLab,
                    x: 30.0,
                    z: 0.0,
                    is_side: true,
                    power_state: BuildingPowerState::Alert,
                    prerequisites: vec!["d02".into()],
                    alert_terms: vec!["scheduler".into()],
                },
                CompiledBuilding {
                    id: "d05".into(),
                    stage_id: "05-storage".into(),
                    title: "儲存鑄造廠".into(),
                    prefab: BuildingPrefab::CodeFoundry,
                    x: 40.0,
                    z: 0.0,
                    is_side: false,
                    power_state: BuildingPowerState::Dim,
                    prerequisites: vec!["d03".into()],
                    alert_terms: vec![],
                },
                CompiledBuilding {
                    id: "d06".into(),
                    stage_id: "06-ingress".into(),
                    title: "邊界議事穹頂".into(),
                    prefab: BuildingPrefab::TheaterDome,
                    x: 50.0,
                    z: 0.0,
                    is_side: true,
                    power_state: BuildingPowerState::Dim,
                    prerequisites: vec!["d05".into()],
                    alert_terms: vec![],
                },
            ],
            fiber_links: vec![],
            term_count: 107,
            stage_count: 14,
        }
    }

    #[test]
    fn all_three_layout_presets_pass_four_spatial_gates() {
        let dist = sample_district();
        for preset in [
            LayoutPreset::LinearAvenue,
            LayoutPreset::CentralPlaza,
            LayoutPreset::BranchingCampus,
        ] {
            let bp = compile_district_blueprint(&dist, preset);
            assert!(
                bp.validation.passed,
                "preset {:?} failed: {:?}",
                preset, bp.validation
            );
            assert_eq!(bp.validation.reachable_buildings, 6);
            assert_eq!(bp.validation.reachable_fixtures, 18);
            assert!(bp.validation.unknown_pieces.is_empty());
            assert!(bp.validation.overlap_cells.is_empty());
            assert!(bp.validation.blocked_doors.is_empty());
        }
    }

    #[test]
    fn whitelist_gate_rejects_hallucinated_ramen_shop() {
        let mut bp = compile_district_blueprint(&sample_district(), LayoutPreset::LinearAvenue);
        bp.pieces.push(PlacedPiece {
            x: 8,
            y: 1,
            z: 10,
            rot: 0,
            piece_id: "prop.ramen-shop".into(),
            tint: None,
            label: Some("拉麵店".into()),
            building_id: None,
            term_id: None,
            role: None,
        });
        let report = validate_blueprint(&bp);
        assert!(!report.passed);
        assert_eq!(report.unknown_pieces, vec!["prop.ramen-shop"]);
    }

    #[test]
    fn bfs_gate_detects_blocked_open_doorway() {
        let mut bp = compile_district_blueprint(&sample_district(), LayoutPreset::LinearAvenue);
        let door = bp.buildings[0].door_cell;
        // Replace open portal with solid wall -> must fail Gate 3 & Gate 4!
        for p in &mut bp.pieces {
            if p.x == door.0 && p.y == 1 && p.z == door.1 {
                p.piece_id = "wall.titanium-panel".into();
            }
        }
        let report = validate_blueprint(&bp);
        assert!(!report.passed);
        assert!(report.blocked_doors.contains(&"d01".to_string()));
        assert!(report.unreachable_targets.iter().any(|t| t == "building:d01"));
    }
}
