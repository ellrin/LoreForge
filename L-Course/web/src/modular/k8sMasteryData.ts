import { campus } from "./campus";
import type { DataCenterBaySpec, DataCenterNpcSpec } from "./DataCenterScene";
import type { TacticalStepDef } from "./stageCatalog";

export interface DataCenterStageMission {
  stageId: string;
  bayId: string;
  order: number;
  title: string;
  isSide?: boolean;
  concepts: string[];
  /** Junior engineer's real-world incident trigger */
  juniorName: string;
  juniorCry: string;
  /** Master who walks over when player clicks "呼叫大師過來指導" */
  masterId: string;
  masterName: string;
  masterTitle: string;
  masterSocraticHint: string;
  masterExplanation: string;
  /** Matching Digital Lecture Board topic ID */
  lectureTopicId: string;
  /** Playable hands-on terminal verification steps */
  steps: TacticalStepDef[];
  decodesTerms: string[];
}

export const DATACENTER_BAYS: DataCenterBaySpec[] = [
  {
    id: "bay-a-control",
    code: "A 區",
    title: "控制平面叢集",
    courseId: "k8s-campaign",
    gridX: 5.8,
    gridZ: 10.2,
    accentHex: "#38BDF8",
    status: "alert",
    rackStyle: "control",
    masterNpcId: "master-tower",
  },
  {
    id: "bay-b-pods",
    code: "B 區",
    title: "Pod 與隔離機櫃",
    courseId: "k8s-campaign",
    gridX: 14.2,
    gridZ: 10.2,
    accentHex: "#2DD4BF",
    status: "lit",
    rackStyle: "worker",
    masterNpcId: "master-capsule",
  },
  {
    id: "bay-c-deploy",
    code: "C 區",
    title: "自癒與滾動叢集",
    courseId: "k8s-campaign",
    gridX: 3.8,
    gridZ: 4.5,
    accentHex: "#F59E0B",
    status: "lit",
    rackStyle: "worker",
    masterNpcId: "master-capsule",
  },
  {
    id: "bay-d-network",
    code: "D 區",
    title: "Service 與 DNS 核心",
    courseId: "k8s-campaign",
    gridX: 10.0,
    gridZ: 4.5,
    accentHex: "#818CF8",
    status: "lit",
    rackStyle: "network",
    masterNpcId: "master-tower",
  },
  {
    id: "bay-e-kuberay",
    code: "E 區",
    title: "KubeRay GPU 算力區",
    courseId: "kuberay-campaign",
    gridX: 16.2,
    gridZ: 4.5,
    accentHex: "#A3FF12",
    status: "lit",
    rackStyle: "gpu",
    masterNpcId: "master-flux",
  },
];

export const DATACENTER_NPCS: DataCenterNpcSpec[] = [
  {
    id: "junior-an",
    name: "小安 · 菜鳥工程師",
    role: "junior",
    homeGridX: 4.4,
    homeGridZ: 11.4,
    bayId: "bay-a-control",
    appearance: {
      age: "Young adult",
      jacket: "Bomber",
      trousers: "Cargo",
      hair: "Crop",
      hairColour: "#2B2623",
      fabric: "#3A4F63",
      bottom: "#1E2530",
      accent: "#F59E0B",
      glasses: "None",
      bag: "Rucksack",
    },
  },
  {
    id: "master-tower",
    name: "塔台教授",
    role: "master",
    homeGridX: 10.0,
    homeGridZ: 7.4,
    bayId: "bay-a-control",
    appearance: {
      age: "Middle-aged",
      jacket: "Trench",
      trousers: "Tapered",
      hair: "Shaved",
      hairColour: "#20242B",
      fabric: "#1F354D",
      bottom: "#151C26",
      accent: "#38BDF8",
      glasses: "Square",
      bag: "None",
    },
  },
  {
    id: "master-capsule",
    name: "艙位教授",
    role: "master",
    homeGridX: 12.6,
    homeGridZ: 11.4,
    bayId: "bay-b-pods",
    appearance: {
      age: "Middle-aged",
      jacket: "Overcoat",
      trousers: "Pleated",
      hair: "Sweep",
      hairColour: "#7C8A9A",
      fabric: "#263B3A",
      bottom: "#182128",
      accent: "#2DD4BF",
      glasses: "Round",
      bag: "Satchel",
    },
  },
  {
    id: "master-flux",
    name: "流光教授",
    role: "master",
    homeGridX: 14.8,
    homeGridZ: 6.4,
    bayId: "bay-e-kuberay",
    appearance: {
      age: "Senior",
      jacket: "Overcoat",
      trousers: "Tapered",
      hair: "Sweep",
      hairColour: "#CBD5E1",
      fabric: "#2A3347",
      bottom: "#171C28",
      accent: "#A3FF12",
      glasses: "Square",
      bag: "None",
    },
  },
  {
    id: "senior-kai",
    name: "阿凱 · 資深工程師",
    role: "senior",
    homeGridX: 7.4,
    homeGridZ: 6.4,
    bayId: "bay-d-network",
    appearance: {
      age: "Adult",
      jacket: "Bomber",
      trousers: "Cargo",
      hair: "Undercut",
      hairColour: "#1E222B",
      fabric: "#2E3545",
      bottom: "#1A1E26",
      accent: "#818CF8",
      glasses: "None",
      bag: "None",
    },
  },
];

/**
 * ALL 14 Real K8s Mastery Missions (12 Main + 2 Docker Side Missions) + KubeRay Core Bay Missions!
 * Every mission is playable via:
 *   Junior Incident Cry -> Hands-on Terminal Fix -> Optional "呼叫大師走過來指導" -> Optional Digital Lecture Board!
 */
export const DATACENTER_MISSIONS: DataCenterStageMission[] = campus.missions;

export function getMissionsForBay(bayId: string): DataCenterStageMission[] {
  return DATACENTER_MISSIONS.filter((m) => m.bayId === bayId).sort((a, b) => a.order - b.order);
}

export function getMasterNpc(masterId: string): DataCenterNpcSpec {
  return (
    DATACENTER_NPCS.find((n) => n.id === masterId) ??
    DATACENTER_NPCS.find((n) => n.role === "master")!
  );
}
