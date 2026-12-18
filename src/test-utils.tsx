import type { ReactElement } from "react";
import { render } from "@testing-library/react";
import { MemoryRouter } from "react-router";
import { QueryClientProvider } from "@tanstack/react-query";
import { createQueryClient } from "./app/queryClient";

/** Renders a screen with the router and query client it needs. */
export function renderWithProviders(ui: ReactElement, route = "/") {
  const client = createQueryClient();
  return { client, ...render(<QueryClientProvider client={client}><MemoryRouter initialEntries={[route]}>{ui}</MemoryRouter></QueryClientProvider>) };
}
