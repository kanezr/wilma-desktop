import React from "react";
import ReactDOM from "react-dom/client";
import { BrowserRouter } from "react-router-dom";
import App from "./app/App";
import { TrayQuickLook } from "./app/TrayQuickLook";
import "./i18n";
import "./style.css";
import { ThemeProvider } from "./theme/ThemeProvider";

const rootElement = document.getElementById("root");
const isTrayPopup = new URLSearchParams(window.location.search).has("tray");

if (!rootElement) {
  throw new Error("The application root element is missing.");
}

ReactDOM.createRoot(rootElement).render(
  <React.StrictMode>
    {isTrayPopup ? (
      <TrayQuickLook />
    ) : (
      <BrowserRouter>
        <ThemeProvider>
          <App />
        </ThemeProvider>
      </BrowserRouter>
    )}
  </React.StrictMode>,
);
