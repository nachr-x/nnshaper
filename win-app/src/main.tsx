import React from "react";
import ReactDOM from "react-dom/client";
import "./styles.css";
import { PopoverApp } from "./views/PopoverApp";
import { PillApp } from "./views/PillApp";
import { SettingsApp } from "./views/SettingsApp";

const params = new URLSearchParams(window.location.search);
const view = params.get("view") || "popover";
document.documentElement.dataset.view = view;

const Root = view === "pill" ? PillApp : view === "settings" ? SettingsApp : PopoverApp;

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <Root />
  </React.StrictMode>
);
