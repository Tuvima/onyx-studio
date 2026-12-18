import { describe, expect, it } from "vitest";
import { screen } from "@testing-library/react";
import { renderWithProviders } from "./test-utils";
import App from "./App";
import { getAppInfo } from "./lib/api";

describe("App shell", () => {
  it("shows the four navigation links", async () => {
    renderWithProviders(<App />, "/chat");
    const nav = await screen.findByRole("navigation", { name: "Main" });
    expect(nav.querySelector('a[href="/chat"]')).not.toBeNull();
    expect(screen.getByRole("link", { name: "Chat" })).toBeTruthy();
    expect(screen.getByRole("link", { name: "Models" })).toBeTruthy();
    expect(screen.getByRole("link", { name: "Dashboard" })).toBeTruthy();
    expect(screen.getByRole("link", { name: "Settings" })).toBeTruthy();
  });

  it("has no setup wizard: a first launch opens straight on the Models screen", async () => {
    localStorage.removeItem("onyx-preview-setup-state");
    renderWithProviders(<App />, "/chat");
    expect(await screen.findByRole("heading", { name: "Models" })).toBeTruthy();
    expect(screen.queryByText("Welcome to Onyx Studio")).toBeNull();
  });

  it("returns a browser preview app info outside Tauri", async () => {
    const info = await getAppInfo();
    expect(info.name).toBe("Onyx Studio");
    expect(info.platform).toBe("browser");
  });
});
