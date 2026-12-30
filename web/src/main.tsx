import { createRoot } from "react-dom/client";
import { App } from "./App";
import "@fontsource-variable/inter/opsz.css";
import "./style.css";

// `VITE_DEMO=1` builds the demo, with made-up data instead of an API. Without
// it, none of this is part of the build.
if (import.meta.env.VITE_DEMO) (await import("./demo/server")).installDemo();

const root = document.getElementById("root");
if (root) createRoot(root).render(<App />);
