import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import "./global.css";
import { currentWindowLabel } from "./lib/ipc";

const root = document.getElementById("root");
if (!root) throw new Error("index.html에 #root 요소가 없습니다.");

createRoot(root).render(
  <StrictMode>
    <App windowLabel={currentWindowLabel()} />
  </StrictMode>,
);
