import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { HashRouter } from "react-router";
import { QueryClientProvider } from "@tanstack/react-query";
import App from "./App";
import { createQueryClient } from "./app/queryClient";
import { initTransport } from "./lib/api";
import "./styles/tokens.css";

const queryClient = createQueryClient();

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
