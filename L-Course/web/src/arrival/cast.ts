import type { ComponentType } from "react";
import type { Group } from "three";
import {
  buildCitizenAvatar,
  disposeAvatar,
  loadFace,
  poseAvatar,
} from "../modular/character/model";
import {
  DEFAULT_APPEARANCE,
  sanitizeAppearance,
  styles,
} from "../modular/character/styles";
import type { CharacterAppearance } from "../modular/character/types";

export type Look = Record<string, unknown>;
export type Cast = {
  make: (
    look: Look,
    companion: boolean,
  ) => {
    root: Group;
    pose: (phase: number, moving: boolean) => void;
    dispose: () => void;
  };
  restore: (value: unknown, companion: boolean) => Look;
  Editor?: ComponentType<{
    look: Look;
    characterName: string;
    draft?: Look;
    onDraft: (next: Look) => void;
    save: (value: Look) => void;
  }>;
};

/** Canonical LoreForge Echo companion silhouette (yellow hair, purple coat, mint headset, red shades). */
const ECHO_COMPANION: CharacterAppearance = {
  ...styles["Night courier"],
  hair: "Bob",
  hairColour: "#ffd23f",
  skin: "#e8f1ff",
  fabric: "#b98cff",
  bottom: "#5b429e",
  accent: "#8df5cf",
  headset: true,
  glasses: "Tinted",
  lens: "#ff3048",
  ride: "None",
  height: 168,
};

function restoreLook(value: unknown, companion: boolean): Look {
  const base = companion ? ECHO_COMPANION : DEFAULT_APPEARANCE;
  if (!value || typeof value !== "object") return { ...base };
  const clean = sanitizeAppearance(value as Partial<CharacterAppearance>, base);
  return { ...clean };
}

/**
 * Always use L-Course's unified LangGame 3D character engine (`modular/character/*`) so all 20
 * hairstyles, 8 jackets, 6 bottoms, 5 hats, scarf, and face/body sculpting parameters render
 * identically across Character Studio, campus street, study room, and every college classroom.
 */
export async function loadCast(): Promise<Cast> {
  await loadFace();
  return {
    restore: restoreLook,
    make(look, companion) {
      const appearance = sanitizeAppearance(
        look as Partial<CharacterAppearance>,
        companion ? ECHO_COMPANION : DEFAULT_APPEARANCE,
      );
      const handle = buildCitizenAvatar({ appearance });
      return {
        root: handle.root,
        pose(phase: number, moving: boolean) {
          poseAvatar(handle, moving ? 0.37 * Math.sin(phase) : companion ? -0.1 : 0.15);
          handle.head.rotation.y = moving ? 0 : companion ? -0.37 : -0.1;
          handle.head.rotation.x = moving ? 0 : companion ? 0.29 : 0.09;
        },
        dispose: () => disposeAvatar(handle.root),
      };
    },
  };
}
