export type Screen =
  | "home"
  | "district"
  | "map"
  | "buildings"
  | "street"
  | "room"
  | "console"
  | "dialogue"
  | "inventory"
  | "cabinet"
  | "manual"
  | "rumor"
  | "quests"
  | "analytics"
  | "drawer"
  | "widget"
  | "scholar"
  | "inbox"
  | "medical";

export type ScreenProps = {
  go: (screen: Screen) => void;
  back: () => void;
  theme: string;
  light: boolean;
  progress: Record<string, boolean>;
  mark: (key: string, done?: boolean) => void;
  screen: Screen;
};
