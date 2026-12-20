import type { ScreenProps } from "../shared";
import { Console, Dialogue, Room } from "./lab";
import { Cabinet, Inventory, Quests } from "./kit";
import { Manual, Rumor } from "./fieldnotes";
import "./lesson.css";
const screens = {
  console: Console,
  dialogue: Dialogue,
  room: Room,
  cabinet: Cabinet,
  inventory: Inventory,
  quests: Quests,
  manual: Manual,
  rumor: Rumor,
};
export default function Lesson(props: ScreenProps) {
  const Scene = screens[props.screen as keyof typeof screens] || Room;
  return <Scene key={props.screen} {...props} />;
}
