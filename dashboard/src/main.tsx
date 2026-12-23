import { ThemeProvider } from "@alexgorbatchev/shadcn";
import { CSPProvider } from "@base-ui/react/csp-provider";
import { createRoot } from "react-dom/client";
import { SessionClient } from "./client";
import { Dashboard } from "./components/Dashboard";
import "./styles.css";
const root = document.getElementById("root");
if (!root) throw new Error("Missing dashboard mount point");
createRoot(root).render(
  <CSPProvider disableStyleElements>
    <ThemeProvider defaultTheme="system" storageKey="browser-sessions.theme">
      <Dashboard client={new SessionClient()} />
    </ThemeProvider>
  </CSPProvider>,
);
