import { describe, expect, it } from "vitest";
import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { listInstructions } from "../../lib/api";
import { renderWithProviders } from "../../test-utils";
import { SettingsPage } from "./index";

async function open() {
  renderWithProviders(<SettingsPage />, "/settings?tab=instructions");
  await screen.findByRole("button", { name: "New instruction" });
}

async function create(name: string, text: string) {
  await userEvent.click(screen.getByRole("button", { name: "New instruction" }));
  const dialog = await screen.findByRole("dialog", { name: "New instruction" });
  await userEvent.type(within(dialog).getByRole("textbox", { name: "Name" }), name);
  await userEvent.type(within(dialog).getByRole("textbox", { name: "What the AI should do" }), text);
  await userEvent.click(within(dialog).getByRole("radio", { name: "Quick" }));
  await userEvent.click(within(dialog).getByRole("button", { name: "Save" }));
  await screen.findByText(name);
}

describe("Settings › Instructions", () => {
  it("creates, edits, duplicates and deletes with undo", async () => {
    await open();
    expect(await screen.findByText("No instructions yet")).toBeTruthy();
    await create("Friendly tutor", "Explain simply.");
    expect(screen.getByText("Thinking: Quick")).toBeTruthy();

    await userEvent.click(screen.getByRole("button", { name: "Edit Friendly tutor" }));
    const dialog = await screen.findByRole("dialog", { name: "Edit instruction" });
    const text = within(dialog).getByRole("textbox", { name: "What the AI should do" });
    await userEvent.clear(text);
    await userEvent.type(text, "Explain very simply.");
    await userEvent.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(await screen.findByText("Explain very simply.")).toBeTruthy();

    await userEvent.click(screen.getByRole("button", { name: "Duplicate Friendly tutor" }));
    expect(await screen.findByText("Friendly tutor copy")).toBeTruthy();

    await userEvent.click(screen.getByRole("button", { name: "Delete Friendly tutor copy" }));
    expect(await screen.findByText(/Deleted “Friendly tutor copy”/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Edit Friendly tutor copy" })).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Undo" }));
    expect(await screen.findByRole("button", { name: "Edit Friendly tutor copy" })).toBeTruthy();
    expect((await listInstructions()).filter((i) => i.name === "Friendly tutor copy")).toHaveLength(1);
  });

  it("needs a name before it can be saved", async () => {
    await open();
    await userEvent.click(screen.getByRole("button", { name: "New instruction" }));
    const dialog = await screen.findByRole("dialog", { name: "New instruction" });
    expect((within(dialog).getByRole("button", { name: "Save" }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("imports a shared file and refuses one that is not ours", async () => {
    await open();
    const input = screen.getByLabelText("Import instructions file");
    const good = JSON.stringify({ format: "onyx-instructions", version: 1, instructions: [{ name: "Imported helper", text: "Hello" }] });
    await userEvent.upload(input, new File([good], "x.onyx-instructions.json", { type: "application/json" }), { applyAccept: false });
    expect(await screen.findByText(/Added “Imported helper”/)).toBeTruthy();
    expect(await screen.findByText("Imported helper")).toBeTruthy();
    const before = (await listInstructions()).length;
    await userEvent.upload(input, new File(["{\"hello\":1}"], "bad.json", { type: "application/json" }), { applyAccept: false });
    expect(await screen.findByText("That isn't an Onyx Studio instructions file.")).toBeTruthy();
    await waitFor(async () => expect((await listInstructions()).length).toBe(before));
  });
});
