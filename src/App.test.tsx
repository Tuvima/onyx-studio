import { describe, expect, it } from "vitest";
import { render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router";
import App from "./App";
import { getAppInfo } from "./lib/api";

describe("App shell", () => {
  it("shows the four navigation links", () => {
    render(
      <MemoryRouter initialEntries={["/chat"]}>
        <App />
      </MemoryRouter>,
    );
    const nav = screen.getByRole("navigation", { name: "Main" });
    expect(nav.querySelector('a[href="/chat"]')).not.toBeNull();
    expect(screen.getByRole("link", { name: "Chat" })).toBeTruthy();
    expect(screen.getByRole("link", { name: "Models" })).toBeTruthy();
    expect(screen.getByRole("link", { name: "Dashboard" })).toBeTruthy();
    expect(screen.getByRole("link", { name: "Settings" })).toBeTruthy();
  });

  it("returns a browser preview app info outside Tauri", async () => {
    const info = await getAppInfo();
    expect(info.name).toBe("Onyx Studio");
    expect(info.platform).toBe("browser");
  });
});
