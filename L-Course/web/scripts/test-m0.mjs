// M0 Contract & Logic Unit Tests (runs cleanly in pure Node via ts/esbuild or Vite SSR transform)
import assert from "node:assert/strict";
import { createServer } from "vite";
import path from "node:path";
import { fileURLToPath } from "node:url";

const webRoot = path.resolve(fileURLToPath(new URL("..", import.meta.url)));

const vite = await createServer({
  root: webRoot,
  server: { middlewareMode: true },
  appType: "custom",
  logLevel: "error",
  optimizeDeps: { noDiscovery: true },
});

try {
  const resolver = await vite.ssrLoadModule("/src/modular/objectiveResolver.ts");
  const roadGraph = await vite.ssrLoadModule("/src/modular/roadGraph.ts");
  const contracts = await vite.ssrLoadModule("/../contracts/types.ts");

  // 1. Exact ID matching in isStepDone (1 vs 10 MUST NOT collide; doc-k8s-01 vs doc-k8s-10 MUST NOT collide)
  assert.equal(
    resolver.isStepDone(
      { facility: "lecture", lectureTopicId: "1" },
      { completedLectureIds: ["10"], completedStageIds: [] },
    ),
    false,
    'completedLectureIds=["10"] must NOT mark lecture "1" done',
  );
  assert.equal(
    resolver.isStepDone(
      { facility: "lecture", lectureTopicId: "10" },
      { completedLectureIds: ["1"], completedStageIds: [] },
    ),
    false,
    'completedLectureIds=["1"] must NOT mark lecture "10" done',
  );
  assert.equal(
    resolver.isStepDone(
      { facility: "lecture", lectureTopicId: "doc-k8s-01" },
      { completedLectureIds: ["doc-k8s-10"], completedStageIds: [] },
    ),
    false,
    'completedLectureIds=["doc-k8s-10"] must NOT mark "doc-k8s-01" done',
  );
  assert.equal(
    resolver.isStepDone(
      { facility: "lecture", lectureTopicId: "1" },
      { completedLectureIds: ["1"], completedStageIds: [] },
    ),
    true,
    'exact lecture ID "1" must match',
  );
  assert.equal(
    resolver.isStepDone(
      { facility: "datacenter", stageIds: ["stage-1"] },
      { completedLectureIds: [], completedStageIds: ["stage-10"] },
    ),
    false,
    'stageIds=["stage-1"] must NOT match "stage-10"',
  );

  // 2. Legacy progress backup + exact alias migration
  const mem = new Map([
    ["lcourse.completed.lectures.v2", JSON.stringify({ "k8s-campaign": ["k8s-01", "10", "math-llm-attention"] })],
    ["lcourse.completed.stages.v1", JSON.stringify({ "k8s-campaign": ["k8s-01-why-k8s-architecture"] })],
  ]);
  const storage = {
    getItem: (k) => mem.get(k) ?? null,
    setItem: (k, v) => { mem.set(k, v); },
  };
  const migrated = resolver.backupAndMigrateLegacyProgress(storage);
  assert.equal(migrated.backedUp, true, "legacy progress must be backed up");
  assert.equal(migrated.migratedLectures, 2, "explicit legacy aliases normalized");
  assert.ok(mem.has(resolver.PROGRESS_BACKUP_KEY), "backup key created");
  const normalizedLectures = JSON.parse(mem.get("lcourse.completed.lectures.v2"))["k8s-campaign"];
  assert.deepEqual(normalizedLectures, ["doc-k8s-01", "10", "math-transformer-attention"]);
  // Second run is idempotent
  const second = resolver.backupAndMigrateLegacyProgress(storage);
  assert.equal(second.backedUp, false);
  assert.equal(second.migratedLectures, 0);

  // 3. Frozen 6x4 CampusMap (24 buildings, 35 intersections, 58 road segments, 28m spacing)
  const cmap = roadGraph.DEFAULT_CAMPUS_MAP;
  assert.equal(cmap.cols, 6);
  assert.equal(cmap.rows, 4);
  assert.equal(cmap.blockSpacingM, 28);
  assert.equal(cmap.buildings.length, 24);
  assert.equal(cmap.roadGraph.nodes.length, 35);
  assert.equal(cmap.roadGraph.edges.length, 58);

  const lighting = roadGraph.computeCourseRoadLighting(
    [0, 0],
    ["digital-lecture-hall", "supercompute-datacenter", "dept-csie"],
    "digital-lecture-hall",
  );
  assert.ok(lighting.orderedCourseEdgeIds.length >= 3, "course road lighting produces connected edges");
  assert.ok(lighting.nextStepEdgeIds.length >= 1, "next step edges non-empty");
  assert.equal(lighting.nextBuildingId, "digital-lecture-hall");

  // 4. Legacy facility ID aliases resolve cleanly
  assert.equal(roadGraph.canonicalCampusBuildingId("language-quarter"), "dept-lang");
  assert.equal(roadGraph.canonicalCampusBuildingId("mind-dev-lab"), "dept-psy");
  assert.equal(roadGraph.canonicalCampusBuildingId("philosophy-salon"), "dept-phil");

  // 5. Fixed writeback key formatters
  assert.equal(
    contracts.formatBrainWritebackKey("Physical-AI", "PID Damping"),
    "lorecourse:brain:physical-ai::pid damping",
  );
  assert.equal(
    contracts.formatChronWritebackKey("KubeRay", "2026-12-30T10:00:00Z"),
    "lorecourse:chron:kuberay::2026-12-30",
  );

  console.log("M0 unit tests OK: isStepDone exact ID, legacy backup/migration, 24-building 58-edge CampusMap, writeback keys.");
} finally {
  await vite.close();
}
