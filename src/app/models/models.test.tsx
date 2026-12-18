import { describe, expect, it } from "vitest";
import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { renderWithProviders } from "../../test-utils";
import { cancelDownload, listDownloads } from "../../lib/api";
import { ModelsPage } from "./index";

async function list() {
  const l = await screen.findByRole("list", { name: "Models list" });
  await within(l).findByText("Gemma 4 (12B)");
  return l;
}

describe("Models screen (browser preview API)", () => {
  it("lists models with size, a short fit label and Downloaded, beside the selected model's page", async () => {
    renderWithProviders(<ModelsPage />, "/models");
    const l = await list();
    const qwen = within(l).getByText("Qwen4 (35B)").closest("li") as HTMLElement;
    expect(within(qwen).getByText(/34\.4 GB/)).toBeTruthy();
    expect(within(qwen).getByText("● Downloaded")).toBeTruthy();
    expect(await within(qwen).findByText("RAM help")).toBeTruthy();
    expect(within(l).getByText("Gemma 4 (12B)").closest("li")?.textContent).not.toContain("Downloaded");
    // downloaded models come first
    expect(within(within(l).getAllByRole("listitem")[0]).getByText("Qwen4 (35B)")).toBeTruthy();
  });

  it("selects the best fit for this PC at first, with chips for this PC", async () => {
    renderWithProviders(<ModelsPage />, "/models");
    await list();
    const page = await screen.findByRole("article", { name: "Qwen4 (35B)" });
    expect(within(page).getByText("Best fit for this PC")).toBeTruthy();
    const pc = within(page).getByRole("list", { name: "This PC" });
    expect(within(pc).getByText(/RTX 5080/)).toBeTruthy();
    expect(within(pc).getByText(/RAM .* GB .* free/)).toBeTruthy();
    expect(within(pc).getByText(/Models drive/)).toBeTruthy();
    // what it can do and collapsed technical details
    const can = within(page).getByRole("list", { name: "Abilities" });
    for (const t of ["Text", "Sees images", "Watches videos", "Long documents"]) expect(within(can).getByText(t)).toBeTruthy();
    expect(within(page).queryByText("Repository")).toBeNull();
    await userEvent.click(within(page).getByRole("button", { name: "Technical details" }));
    expect(within(page).getByText("Repository")).toBeTruthy();
  });

  it("opens another model's page, with Download for one that is not on this PC", async () => {
    renderWithProviders(<ModelsPage />, "/models");
    const l = await list();
    await userEvent.click(within(l).getByText("Gemma 4 (12B)"));
    const page = await screen.findByRole("article", { name: "Gemma 4 (12B)" });
    expect(within(page).getByLabelText("Version")).toBeTruthy();
    expect(within(page).getByRole("button", { name: "Download Gemma 4 (12B)" }).textContent).toMatch(/Download \d+\.\d GB/);
  });

  it("starts a download and shows inline progress, details, and Pause and Cancel", async () => {
    renderWithProviders(<ModelsPage />, "/models");
    const l = await list();
    await userEvent.click(within(l).getByText("Gemma 4 (12B)"));
    await userEvent.click(await screen.findByRole("button", { name: "Download Gemma 4 (12B)" }));
    await waitFor(async () => expect((await listDownloads()).length).toBeGreaterThan(0));
    const page = await screen.findByRole("article", { name: "Gemma 4 (12B)" });
    expect(await within(page).findByRole("button", { name: "Pause downloading Gemma 4 (12B)" })).toBeTruthy();
    expect(within(page).getByRole("button", { name: "Cancel downloading Gemma 4 (12B)" })).toBeTruthy();
    expect(within(page).getByRole("progressbar", { name: "Downloading Gemma 4 (12B)" })).toBeTruthy();
    expect(within(page).getByText(/of .* GB · 85\.0 MB\/s · about 4 minutes left/)).toBeTruthy();
    expect(within(page).getByText(/Keeps going in the background/)).toBeTruthy();
    for (const d of await listDownloads()) await cancelDownload(d.id); // the preview keeps downloads between tests
  });

  it("filters with the search box and the chips, and has an On this PC tab", async () => {
    renderWithProviders(<ModelsPage />, "/models");
    const l = await list();
    const chips = screen.getByRole("group", { name: "Filter by what a model can do" });
    await userEvent.click(within(chips).getByRole("button", { name: "Watches videos" }));
    expect(within(l).queryByText("Gemma 4 (12B)")).toBeNull();
    expect(within(l).getByText("Qwen4 (35B)")).toBeTruthy();
    await userEvent.click(within(chips).getByRole("button", { name: "Watches videos" }));
    await userEvent.click(within(chips).getByRole("button", { name: "Fits my PC" }));
    expect(within(chips).getByRole("button", { name: "Fits my PC" }).getAttribute("aria-pressed")).toBe("true");
    await userEvent.click(within(chips).getByRole("button", { name: "Fits my PC" }));
    await userEvent.type(screen.getByRole("searchbox", { name: "Search models" }), "baidu");
    expect(within(l).queryByText("Gemma 4 (12B)")).toBeNull();
    expect(within(l).getByText("ERNIE 5.5 Flash")).toBeTruthy();
    await userEvent.clear(screen.getByRole("searchbox", { name: "Search models" }));
    await userEvent.click(screen.getByRole("tab", { name: /On this PC/ }));
    expect(within(l).queryByText("Gemma 4 (12B)")).toBeNull();
    expect(within(l).getByText("Qwen4 (35B)")).toBeTruthy();
    await userEvent.type(screen.getByRole("searchbox", { name: "Search models" }), "nothing like this");
    expect(await screen.findByText("No models match")).toBeTruthy();
  });

  it("asks before deleting a model", async () => {
    renderWithProviders(<ModelsPage />, "/models");
    await list();
    const page = await screen.findByRole("article", { name: "Qwen4 (35B)" });
    expect(within(page).getByRole("button", { name: "Start chat with Qwen4 (35B)" })).toBeTruthy();
    await userEvent.click(within(page).getByRole("button", { name: "More for Qwen4 (35B)" }));
    await userEvent.click(screen.getByRole("menuitem", { name: "Delete" }));
    expect(await screen.findByRole("dialog", { name: /Delete Qwen4/ })).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Keep it" }));
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("links to Add from a link in Settings", async () => {
    renderWithProviders(<ModelsPage />, "/models");
    const link = await screen.findByRole("link", { name: "Add from a link" });
    expect(link.getAttribute("href")).toBe("/settings?tab=sources");
  });
});
