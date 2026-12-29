import { api } from "./api";
import type { DistrictOption } from "./blueprintData";
import type { Lesson } from "./lessonAdapter";

export interface Paper {
  id: string;
  title: string;
  authors?: string[];
  year: number | null;
  venue?: string | null;
  url?: string | null;
  abstract?: string | null;
  citations?: number | null;
  isReview?: boolean;
  preprint?: boolean;
  isOa?: boolean;
  pdfUrl?: string | null;
  arxiv?: string | null;
  manual?: boolean;
  topic?: string | null;
  note?: string;
  districtId: string;
  roadTo?: string | null;
  state: "watch" | "waiting" | "library" | "read";
  ready?: boolean;
  problem?: string | null;
  covers?: string[];
  effect?: { kind: "support" | "extend" | "challenge" | "replace" | "none"; change: string; why: string; concept: string; by: string; merged: boolean | null };
  overturns?: boolean;
}
export interface Street {
  stations: Paper[];
  library: number;
  decide: Paper[];
  merge: Array<{ districtId: string; topic: string; count: number }>;
  ripe: string[];
}
export const LAB = "research-lab";
export const EMPTY_STREET: Street = { stations: [], library: 0, decide: [], merge: [], ripe: [] };
export const byline = (p: Paper) => [p.authors?.[0] && `${p.authors[0]}${(p.authors.length ?? 0) > 1 ? " 等" : ""}`, p.year, p.preprint ? "預印本" : p.venue].filter(Boolean).join(" · ");

export interface Place { districtId: string; title: string; roadTo: string | null; roadTitle: string | null }
export type Preview =
  | { kind: "paper"; paper: Paper; place: Place; already?: string | null }
  | { kind: "topic"; topic: string; papers: Paper[]; place: Place };
export interface Opened { paper: Paper; covers: Paper[]; lesson: Lesson | null; problem: string | null; readerProgress: number | null }

export const loadStreet = (district: string) => api<Street>(`/api/frontier?district=${encodeURIComponent(district)}`);
export const previewReference = (reference: string) => api<Preview>("/api/frontier/preview", "POST", { reference });
export const previewPdf = (file: File) => api<Preview>(`/api/frontier/pdf?name=${encodeURIComponent(file.name)}`, "POST", file);
export const addPapers = (body: { paper?: Paper; topic?: string; papers?: Paper[]; mode?: "quick" | "full"; districtId?: string }) =>
  api<{ stations: Paper[]; ripe: string[] }>("/api/frontier/add", "POST", body);
export interface FolderImportResult {
  ok: boolean;
  folder: string;
  topic: string;
  place: { districtId: string; title: string };
  imported: number;
  skipped: Array<{ file: string; error: string }>;
}
export const importFolderPapers = (body: { folder: string; topic?: string; mode?: "quick" | "full"; recursive?: boolean; districtId?: string }) =>
  api<FolderImportResult>("/api/courses/from-folder", "POST", body);
export const openStation = (id: string) => api<Opened>(`/api/frontier/${encodeURIComponent(id)}/open`, "POST", {});

/** What someone pastes outside a text field when they mean a paper. */
export const looksLikePaper = (text: string) => /^(https?:\/\/\S+|(doi:\s*)?10\.\d{4,9}\/\S+|arxiv:\s*\S+|\d{4}\.\d{4,5}(v\d+)?)$/i.test(text.trim());

export interface Syllabus {
  districtId: string;
  title: string;
  stages: Array<{ id: string; title: string; ring: string; act: string; concepts: string[]; painHook: string; observableCheck: string }>;
  farBridges?: Array<{ topicZh: string; whyNeededNow: string }>;
}
const ACTS: Record<string, string> = { "1": "痛點", "2": "試做", "3": "組裝", "4": "排錯", "5": "前沿" };
export const actName = (act: string) => ACTS[act.match(/\d/)?.[0] ?? ""] ?? "";

const ACCENTS = ["#38BDF8", "#A78BFA", "#34D399", "#F59E0B", "#FB7185", "#22D3EE"];
/** An approved syllabus as a place on the map. */
export function districtOf(s: Syllabus): DistrictOption {
  const n = [...s.districtId].reduce((a, c) => a + c.charCodeAt(0), 0);
  return {
    id: s.districtId,
    title: s.title,
    shortTitle: s.title.slice(0, 8),
    topicSummary: [...new Set(s.stages.flatMap((x) => x.concepts))].slice(0, 5).join(" · "),
    domain: "custom",
    defaultLayout: "linear-avenue",
    accent: ACCENTS[n % ACCENTS.length],
    manifest: { requiredTags: ["theory", "flow-diagram"], templateKind: "generic-seminar", facilityTitle: `${s.title.slice(0, 8)} 研討館` },
    buildings: s.stages.map((x, i) => ({ id: `bldg-${x.id}`, stageId: x.id, title: x.title, topic: x.painHook, powerState: i === 0 ? "lit" : "dim" })),
  };
}
