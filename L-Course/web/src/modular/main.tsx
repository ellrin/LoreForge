import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { loadCampus } from "./campus";
import "./modular.css";

void loadCampus().then(() => import("./ModularApp")).then(({ ModularApp }) => {
  createRoot(document.getElementById("root")!).render(
    <StrictMode>
      <ModularApp />
    </StrictMode>,
  );
});
