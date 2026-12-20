import { lazy, Suspense } from "react";
import type { ScreenProps } from "./shared";

const Arrival = lazy(() => import("./arrival/Arrival"));
const Archive = lazy(() => import("./StreetArchive"));

export default function Street(
  props: ScreenProps & { preferences: () => void; blocked?: boolean },
) {
  // The browser capture script can still reproduce the first edition of the manual.
  const Scene =
    new URLSearchParams(location.search).get("edition") === "1"
      ? Archive
      : Arrival;
  return (
    <Suspense fallback={<div className="lc-loading">前往調度塔…</div>}>
      <Scene {...props} />
    </Suspense>
  );
}
