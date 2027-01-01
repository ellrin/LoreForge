import type {
  CourseMode,
  LessonV2,
  PedagogyMoveId,
  PedagogyPrimitive,
} from "../../../../contracts/types";

export type { CourseMode, LessonV2, PedagogyMoveId, PedagogyPrimitive };

export type MoveCategory = "explore" | "read" | "practice" | "express";

export interface MoveMeta {
  id: PedagogyMoveId;
  labelZh: string;
  primitive: PedagogyPrimitive;
  category: MoveCategory;
  defaultFallback: PedagogyMoveId;
  promptHintZh: string;
}

export interface SelectPayload {
  kind: "select";
  question: string;
  options: string[];
  answerIndex: number;
  hint: string;
  explanation: string;
}

export interface DragPayload {
  kind: "drag";
  prompt: string;
  /** Correct target order of items */
  correctOrder: string[];
  /** Initial shuffled order shown to learner */
  initialOrder: string[];
  hint: string;
  explanation: string;
}

export interface FillPayload {
  kind: "fill";
  stageLabel: "I Do" | "We Do" | "You Do";
  /** Optional progressive derivation lines revealed 1 line at a time (for stepwise-derivation). */
  derivationLines?: string[];
  /** Optional I Do -> We Do -> You Do worked example progression (for faded-worked-example). */
  fadedSteps?: Array<{ stage: "I Do" | "We Do" | "You Do"; text: string }>;
  templateBefore: string;
  templateAfter: string;
  acceptedAnswers: string[];
  placeholder: string;
  hint: string;
  explanation: string;
}

export interface TunePayload {
  kind: "tune";
  prompt: string;
  paramLabel: string;
  min: number;
  max: number;
  step: number;
  initialValue: number;
  targetMin: number;
  targetMax: number;
  unit: string;
  /** Optional fixed control baseline for A/B controlled experiments. */
  baselineValue?: number;
  hint: string;
  explanation: string;
}

export interface SpeakPayload {
  kind: "speak";
  prompt: string;
  keyPoints: string[];
  hint: string;
  explanation: string;
}

export type MoveInteractionPayload =
  | SelectPayload
  | DragPayload
  | FillPayload
  | TunePayload
  | SpeakPayload;

export interface PedagogyBeatSpec {
  id: string;
  heading: string;
  movePrimary: PedagogyMoveId;
  moveFallback: PedagogyMoveId;
  workedExample: string;
  primaryPayload: MoveInteractionPayload;
  fallbackPayload: MoveInteractionPayload;
}

export interface AdaptiveScaffoldState {
  wrongStreak: number;
  correctStreak: number;
  /** Automatically turns true after 2 consecutive wrong answers */
  showWorkedExample: boolean;
  /** Automatically turns true after 2 consecutive correct answers */
  hintsFaded: boolean;
}

export const INITIAL_ADAPTIVE_STATE: AdaptiveScaffoldState = {
  wrongStreak: 0,
  correctStreak: 0,
  showWorkedExample: false,
  hintsFaded: false,
};
