import type { ComponentType } from "react";
import { Group } from "three";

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

// An installation can supply its own character models and outfit editor.
// Keep the public build runnable with no local provider or character files.
const providers = import.meta.glob<{ openCast: () => Promise<Cast> }>(
  "../character/index.tsx",
);
export async function loadCast(): Promise<Cast> {
  const first = Object.values(providers)[0];
  if (first) return (await first()).openCast();
  const { makeWalker } = await import("../Avatar");
  return {
    restore: (value) => ({ ...(value as Look | null) }),
    make(look, companion) {
      const { body, pose, dispose } = makeWalker(companion, look);
      const root = new Group();
      root.add(body);
      return { root, pose, dispose };
    },
  };
}
