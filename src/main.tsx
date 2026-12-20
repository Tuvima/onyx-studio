import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { HashRouter } from "react-router";
import { QueryClientProvider } from "@tanstack/react-query";
import App from "./App";
import { createQueryClient } from "./app/queryClient";
import { initTransport } from "./lib/api";
import { installDropGuard } from "./app/chat/dropGuard";
import "./styles/tokens.css";

const queryClient = createQueryClient();
// A file dropped where nothing takes it is ignored instead of replacing the app with that file.
installDropGuard();

// Choose this PC or the paired host before any screen asks for data.
initTransport()
  .catch(() => undefined)
  .finally(() => {
    createRoot(document.getElementById("root")!).render(
      <StrictMode>
        <QueryClientProvider client={queryClient}>
          <HashRouter>
            <App />
          </HashRouter>
        </QueryClientProvider>
      </StrictMode>,
    );
  });
