import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "./modular.css";
import { ModularApp } from "./ModularApp";

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <ModularApp />
  </StrictMode>,
);
