import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "codexdentist-odontogram/style.css";
import "react-day-picker/style.css";
import "@/styles/globals.css";
import "@/styles/legacy/index.css";
import "@/styles/workspace.css";
import "@/styles/components.css";
import "@/styles/schedule.css";
import "@/styles/workspace-legacy-bridge.css";
import "@/styles/care-record.css";
import "@/styles/management.css";
import { installLegacyApiFetchShim } from "./api";
import { App } from "./App";

installLegacyApiFetchShim();

const rootElement = document.getElementById("root");
if (rootElement) {
  createRoot(rootElement).render(
    <StrictMode>
      <App />
    </StrictMode>,
  );
}
