import example from "../../../packs/campus.json";
import type { DistrictOption } from "./blueprintData";
import type { Def as ConceptDef } from "./concepts";
import type { Diagnosis } from "./diagnosis";
import type { DataCenterStageMission } from "./k8sMasteryData";
import type { DocSeminarLesson } from "./lectureSeminars";
import type { Def as LinkDef } from "./links";
import type { Predict } from "./predictions";
import type { FarBridgeCard, ManualEntry, NpcDialogueScenario } from "./rpgData";
import type { BuildingStageContent } from "./stageCatalog";

/** What the ready-made courses put into the academy. The repo ships a short example; the learner's own
 *  courses are in private/LoreCourse/packs, in the same shape. */
export interface Campus {
  districts: DistrictOption[];
  missions: DataCenterStageMission[];
  /** Lessons shown until the packs have loaded. */
  lessons: DocSeminarLesson[];
  /** Optional supplemental v2 seminars provided by the active pack's campus.json (e.g. private/LoreCourse/packs). */
  docSeminars?: DocSeminarLesson[];
  buildings: Record<string, BuildingStageContent>;
  dialogues: Record<string, NpcDialogueScenario>;
  manual: Record<string, ManualEntry[]>;
  bridges: Record<string, FarBridgeCard[]>;
  links: Record<string, LinkDef[]>;
  taught: Record<string, ConceptDef[]>;
  predictions: Record<string, Record<number, Predict>>;
  diagnoses: Record<string, Diagnosis>;
}

export let campus = example as unknown as Campus;

/** Before the app's modules are read: they take their tables from here once. */
export async function loadCampus() {
  try {
    const r = await fetch("/api/packs/campus.json", { cache: "no-cache" });
    if (r.ok) campus = { ...campus, ...((await r.json()) as Partial<Campus>) };
  } catch { /* the server is away: the example */ }
}
