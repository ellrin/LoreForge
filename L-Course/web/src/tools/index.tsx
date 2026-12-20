import type { ScreenProps } from "../shared";
import { Analytics } from "./Analytics";
import { Drawer, Widget } from "./Drawer";
import { Scholar, Inbox, Medical } from "./Research";
import "./tools.css";

export default function Tools(props: ScreenProps) {
  switch (props.screen) {
    case "analytics":
      return <Analytics {...props} />;
    case "drawer":
      return <Drawer {...props} />;
    case "widget":
      return <Widget {...props} />;
    case "scholar":
      return <Scholar {...props} />;
    case "inbox":
      return <Inbox {...props} />;
    case "medical":
      return <Medical {...props} />;
    default:
      return null;
  }
}
