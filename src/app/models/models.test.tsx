import { describe, expect, it } from "vitest";
import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { renderWithProviders } from "../../test-utils";
import { listDownloads } from "../../lib/api";
import { ModelsPage } from "./index";

describe("Models screen (browser preview API)", () => {
  it("lists models with source, abilities, size, fit and the right action", async () => {
    renderWithProviders(<ModelsPage />, "/models");
    const table = await screen.findByRole("table");
    const qwen = (await within(table).findByText("Qwen4 (35B)")).closest("tr") as HTMLElement;
    expect(within(qwen).getByText("Onyx pick")).toBeTruthy();
    expect(within(qwen).getByText(/Text · Pictures · Video · Long documents/)).toBeTruthy();
    expect(within(qwen).getByText("34.4 GB")).toBeTruthy();
    expect(await within(qwen).findByText("Runs with RAM help")).toBeTruthy();
    // On this PC and not running in the preview: it can be loaded.
    expect(within(qwen).getByRole("button", { name: "Load Qwen4 (35B)" })).toBeTruthy();
    const gemma = screen.getByText("Gemma 4 (12B)").closest("tr") as HTMLElement;
    expect(within(gemma).getByRole("button", { name: "Download Gemma 4 (12B)" })).toBeTruthy();
  });

  it("filters with the sidebar checkboxes and the search box, and shows counts", async () => {
    renderWithProviders(<ModelsPage />, "/models");
    await screen.findByText("Gemma 4 (12B)");
    const filters = screen.getByRole("complementary", { name: "Filters" });
    expect(within(filters).getByRole("button", { name: /Not downloaded\s*3/ })).toBeTruthy();
    await userEvent.click(within(filters).getByRole("button", { name: /Not downloaded/ }));
    expect(screen.queryByText("Gemma 4 (12B)")).toBeNull();
    expect(screen.getByText("Qwen4 (35B)")).toBeTruthy();
    await userEvent.click(within(filters).getByRole("button", { name: /Not downloaded/ }));
    await userEvent.type(screen.getByRole("searchbox", { name: "Search models" }), "baidu");
    expect(screen.queryByText("Gemma 4 (12B)")).toBeNull();
    expect(screen.getByText("ERNIE 5.5 Flash")).toBeTruthy();
    await userEvent.clear(screen.getByRole("searchbox", { name: "Search models" }));
    await userEvent.type(screen.getByRole("searchbox", { name: "Search models" }), "nothing like this");
    expect(await screen.findByText("No models match")).toBeTruthy();
  });

  it("starts a download and then shows progress with Pause", async () => {
    renderWithProviders(<ModelsPage />, "/models");
    await userEvent.click(await screen.findByRole("button", { name: "Download Gemma 4 (12B)" }));
    await waitFor(async () => expect((await listDownloads()).length).toBeGreaterThan(0));
    expect(await screen.findByRole("button", { name: "Pause downloading Gemma 4 (12B)" })).toBeTruthy();
    expect(screen.getByText("42% · Pause")).toBeTruthy();
    expect(screen.getByRole("progressbar", { name: "Downloading Gemma 4 (12B)" })).toBeTruthy();
  });

  it("asks before deleting a model", async () => {
    renderWithProviders(<ModelsPage />, "/models");
    await userEvent.click(await screen.findByRole("button", { name: "More for Qwen4 (35B)" }));
    await userEvent.click(screen.getByRole("menuitem", { name: "Delete" }));
    expect(await screen.findByRole("dialog", { name: /Delete Qwen4/ })).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Keep it" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.getByText("Qwen4 (35B)")).toBeTruthy();
  });

  it("links to Add from a link in Settings", async () => {
    renderWithProviders(<ModelsPage />, "/models");
    const link = await screen.findByRole("link", { name: "Add from a link" });
    expect(link.getAttribute("href")).toBe("/settings?tab=sources");
  });
});
