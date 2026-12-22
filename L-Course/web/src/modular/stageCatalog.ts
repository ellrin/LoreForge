import { campus } from "./campus";
import type { NpcDialogueScenario } from "./rpgData";

export interface TacticalStepDef {
  id: string;
  label: string;
  activeNode: "control" | "workers" | "both";
  prereqHint?: string;
  socraticQuestion: string;
  output: string;
}

export interface BuildingStageContent {
  buildingTitle: string;
  stageId: string;
  stageTitle: string;
  concepts: string[];
  dialogue: NpcDialogueScenario;
  steps: TacticalStepDef[];
}

export const BUILDING_STAGES: Record<string, BuildingStageContent> = campus.buildings;
